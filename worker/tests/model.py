"""Stands in for the AI model, so the drivers can be tested without a key or a
cost. It reads the page's answer out of what it is sent, as a model would, and
prints what each driver asks. Standard library only."""

import http.server
import json
import re
import sys

KEY = "test-key-only-the-gate-has"
ANSWER = "marker-answer: the harbour ferry leaves at seven."


def fill( schema , name="" , defs=None ):
	"""A value that fits a JSON schema."""
	defs = defs or schema.get( "$defs" ) or schema.get( "definitions" ) or {}
	if "$ref" in schema:
		return fill( defs[ schema[ "$ref" ].split( "/" )[ -1 ] ] , name , defs )
	for many in ( "anyOf" , "oneOf" , "allOf" ):
		if schema.get( many ):
			return fill( schema[ many ][ 0 ] , name , defs )
	if "const" in schema:
		return schema[ "const" ]
	if schema.get( "enum" ):
		return schema[ "enum" ][ 0 ]
	kind = schema.get( "type" )
	if isinstance( kind , list ):
		kind = kind[ 0 ]
	if kind == "object":
		return { key: fill( one , key , defs ) for key , one in schema.get( "properties" , {} ).items() }
	return { "array": [] , "boolean": True , "integer": 1 , "number": 1 , "null": None }.get( kind , ANSWER )


def reply( asked ):
	said = json.dumps( asked[ "messages" ] )
	schema = asked.get( "output_config" , {} ).get( "format" , {} ).get( "schema" )
	if schema and "do" in schema.get( "properties" , {} ):
		# Stagehand's loop: look once, then finish.
		done = "nothing yet" not in said
		return "text" , json.dumps( { "do": "done" , "what": ANSWER } if done else { "do": "extract" , "what": "when the ferry leaves" } )
	if schema:
		return "text" , json.dumps( fill( schema ) )
	if asked.get( "tools" ):
		return "tool" , asked[ "tools" ]
	return "text" , said


class Handler( http.server.BaseHTTPRequestHandler ):
	seen = 0

	def do_POST( self ):
		asked = json.loads( self.rfile.read( int( self.headers[ "Content-Length" ] ) ) )
		Handler.seen += 1
		refused = [ name for name in ( "temperature" , "top_p" , "top_k" ) if name in asked ]
		if asked.get( "tool_choice" , {} ).get( "type" ) in ( "any" , "tool" ):
			refused.append( "tool_choice" )
		if self.headers.get( "x-api-key" ) != KEY:
			return self.answer( 401 , { "type": "error" , "error": { "type": "authentication_error" , "message": "wrong key" } } )
		if refused:
			return self.answer( 400 , { "type": "error" , "error": { "type": "invalid_request_error" , "message": f"not supported: {refused}" } } )
		kind , what = reply( asked )
		tools = [ one.get( "name" ) for one in asked.get( "tools" , [] ) ]
		last = json.dumps( asked[ "messages" ][ -1 ] )
		print( json.dumps( { "path": self.path , "stream": asked.get( "stream" , False ) , "tools": tools , "schema": bool( asked.get( "output_config" , {} ).get( "format" ) ) , "last": re.sub( r"[A-Za-z0-9+/]{200,}" , "<data>" , last )[ -1500: ] } ) , flush=True )
		if kind == "tool":
			block = self.use( tools , asked )
		else:
			block = { "type": "text" , "text": self.plain( asked ) if what.startswith( "[" ) else what }
		self.answer( 200 , {
			"id": f"msg_{Handler.seen}" , "type": "message" , "role": "assistant" , "model": asked[ "model" ] , "content": [ block ] ,
			"stop_reason": "tool_use" if block[ "type" ] == "tool_use" else "end_turn" , "stop_sequence": None , "usage": { "input_tokens": 1 , "output_tokens": 1 } ,
		} )

	def use( self , tools , asked ):
		# browser-use: look at the page with its Python, then finish.
		wanted = "finish" if "tool_result" in json.dumps( asked[ "messages" ] ) else "python"
		tool = next( ( one for one in asked[ "tools" ] if one[ "name" ] == wanted ) , asked[ "tools" ][ -1 ] )
		if wanted == "python" and "python" in tools:
			return { "type": "tool_use" , "id": f"toolu_{Handler.seen}" , "name": "python" , "input": { "code": "print( page_info() )" } }
		return { "type": "tool_use" , "id": f"toolu_{Handler.seen}" , "name": tool[ "name" ] , "input": fill( tool.get( "input_schema" , {} ) ) }

	def plain( self , asked ):
		# Skyvern describes its JSON in words. This has the keys of every question it asks.
		return json.dumps( {
			"answer": ANSWER , "output": ANSWER , "user_goal_achieved": True , "user_goal_stage": "done" , "action_plan": "COMPLETE" , "thoughts": "it is there" , "page_info": "the timetable" ,
			"actions": [ { "reasoning": "it is on the page" , "action_type": "COMPLETE" , "id": None , "confidence_float": 1.0 } ] ,
		} )

	def answer( self , status , body ):
		data = json.dumps( body ).encode()
		self.send_response( status )
		self.send_header( "Content-Type" , "application/json" )
		self.send_header( "Content-Length" , str( len( data ) ) )
		self.end_headers()
		self.wfile.write( data )

	def log_message( self , *_ ):
		pass


if __name__ == "__main__":
	http.server.ThreadingHTTPServer( ( "0.0.0.0" , int( sys.argv[ 1 ] ) ) , Handler ).serve_forever()
